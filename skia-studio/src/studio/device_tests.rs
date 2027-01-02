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

/// A key as it comes from the keyboard.
fn press(a: &mut Studio, key: &str) -> Result<()> {
    let chord = keymap::Chord::parse(key).context("no such key")?;
    let held = |m| chord.mods & m != 0;
    a.modifiers(held(keymap::SHIFT), held(keymap::CTRL), held(keymap::ALT));
    let done = a.key(chord, false);
    a.modifiers(false, false, false);
    done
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
    press(&mut a, "Ctrl+Right")?;
    press(&mut a, "Ctrl+Right")?;
    assert_eq!(a.sound.set, 2);
    draw(&mut a, 1440., 900.)?;
    let at = eq::HEAD + 2 * eq::EACH;
    let before = module(&a).params.clone();
    press(&mut a, "Up")?;
    draw(&mut a, 1440., 900.)?;
    press(&mut a, "Right")?;
    draw(&mut a, 1440., 900.)?;
    press(&mut a, "+")?;
    let p = module(&a).params.clone();
    assert!((p[at + 2] - before[at + 2] - 0.5).abs() < 1e-4);
    assert!(p[at + 1] > before[at + 1] && p[at + 3] > before[at + 3]);
    assert!(a.status.contains("3 Freq"), "{}", a.status);
    draw(&mut a, 1440., 900.)?;
    press(&mut a, "Shift+Down")?;
    assert!((p[at + 2] - module(&a).params[at + 2] - 0.1).abs() < 1e-4);
    // Transport and zoom keep their keys on every other page.
    a.action(Action::Tab(Tab::Mixer))?;
    let span = a.span;
    press(&mut a, "+")?;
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
fn sixteen_bands_fit_and_come_when_they_are_wanted() -> Result<()> {
    let mut a = studio(&[Kind::EqPlus])?;
    let steps = a.undo.len();
    let shown = |a: &Studio, i: usize| {
        let part = Device(Part::Handle(i));
        a.hits.iter().any(|h| h.action == part)
    };
    // The first eight wait on the line, the others out of sight.
    assert!((0..8).all(|i| shown(&a, i)) && !(8..16).any(|i| shown(&a, i)));
    let on = |a: &Studio| {
        let p = &module(a).params;
        (0..eq::ALL).filter(|b| eq::kind(p, *b) > 0).count()
    };
    let before = on(&a);
    for n in before..eq::ALL {
        a.device_key(Key::Add)?;
        assert_eq!((on(&a), a.undo.len()), (n + 1, steps + n + 1 - before));
        draw(&mut a, 1160., 740.)?;
        assert!(shown(&a, a.sound.set), "{n}");
    }
    let full = "All sixteen bands are in use";
    assert_eq!(a.device_refusal(Key::Add), Some(full));
    assert_eq!(a.device_key(Key::Add).unwrap_err().to_string(), full);
    // The page speaks of the band that was chosen last.
    assert_eq!(a.sound.set, 15);
    let band = labelled(&a, "Band");
    assert_eq!(a.panel.tools[band].value, "16 of 16");
    let gain = labelled(&a, "Gain");
    let steps = a.undo.len();
    a.adjust(gain, 1)?;
    assert!(module(&a).params[eq::place(15, 2)] > 0.);
    assert_eq!(a.undo.len(), steps + 1);
    // Dragged as any other, and gone with a right click.
    draw(&mut a, 1440., 900.)?;
    let (x, y) = middle(find(&a, Device(Part::Handle(15))));
    a.press(x, y)?;
    a.motion(x + 90., y - 40.);
    a.release()?;
    let p = &module(&a).params;
    assert!(p[eq::place(15, 1)] > 1500. && p[eq::place(15, 2)] > 2.);
    assert_eq!(p[eq::place(14, 1)], 1000.);
    draw(&mut a, 1440., 900.)?;
    let (x, y) = middle(find(&a, Device(Part::Handle(15))));
    a.secondary(x, y)?;
    assert_eq!(on(&a), 15);
    // It stays for as long as it is chosen or the pointer rests on it.
    a.sound.set = 0;
    draw(&mut a, 1440., 900.)?;
    assert!(shown(&a, 15));
    a.motion(5., 5.);
    draw(&mut a, 1440., 900.)?;
    assert!(!shown(&a, 15) && shown(&a, 14));
    Ok(())
}

/// A split of hits and tones shows its meter, and eight chains their borders.
#[test]
fn deeper_splits_draw_what_they_do() -> Result<()> {
    let mut a = studio(&[Kind::FreqSplit])?;
    let count = |a: &Studio| {
        let handle = |h: &&Hit| matches!(h.action, Device(Part::Handle(_)));
        a.hits.iter().filter(handle).count()
    };
    assert_eq!(count(&a), 3);
    let chains = labelled(&a, "Chains");
    for n in 1..5 {
        a.adjust(chains, 1)?;
        draw(&mut a, 1160., 740.)?;
        assert_eq!(count(&a), 3 + n);
    }
    let bands = labelled(&a, "Bands");
    a.adjust(bands, 1)?;
    draw(&mut a, 1160., 740.)?;
    assert_eq!(count(&a), 3, "bands by turns go by three borders");
    // Each chain can be chosen and filled.
    let last = module(&a).chains.len() - 1;
    assert_eq!(module(&a).kind.parts()[last], "Band 8");
    for (w, h) in [(1440., 900.), (1160., 740.), (900., 560.)] {
        let mut a = studio(&[Kind::TransientSplit])?;
        a.viewer.shown[0].levels = [50., 30., 10., 0., 60., 90., 0., 0.];
        draw(&mut a, w, h)?;
    }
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
        (Kind::Isolator, 0, 6),
        (Kind::BandSplit, 1, 1),
        (Kind::Tilt, 0, 2),
        (Kind::Emphasis, 0, 1),
        (Kind::Ladder, 0, 1),
        (Kind::FilterPair, 1, 11),
        (Kind::Comb, 0, 2),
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
        press(&mut a, "Left")?;
        assert!(a.sound_patch().unwrap().valid());
        a.secondary(middle(moved).0, middle(moved).1)?;
        assert_eq!(module(&a).params[param], before, "{kind:?}");
    }
    Ok(())
}

#[test]
fn a_curve_is_drawn_with_the_pointer_and_with_the_keys() -> Result<()> {
    use crate::audio::sound::contour::{nearest, EACH, HEAD, POINTS};
    let mut a = studio(&[Kind::Contour])?;
    a.open_device(0)?;
    draw(&mut a, 1440., 900.)?;
    let undo = a.undo.len();
    let plot = find(&a, Device(Part::Plot));
    let at = |x: f32, y: f32| (plot.x + plot.w * x, plot.y + plot.h * y);
    let (x, y) = at(0.1, 0.03);
    a.press(x, y)?;
    let (x, y) = at(0.5, 0.97);
    a.motion(x, y);
    a.release()?;
    let p = module(&a).params[HEAD..].to_vec();
    let (first, last) = (
        nearest(20. * 1000f32.powf(0.1)),
        nearest(20. * 1000f32.powf(0.5)),
    );
    // One line from the first place to the last, and nothing beside it.
    assert!(p[first] > 20. && p[last] < -44., "{p:?}");
    assert!(p[first..=last].windows(2).all(|w| w[0] > w[1]));
    assert!(p[..first].iter().chain(&p[last + 1..]).all(|v| *v == 0.));
    assert_eq!(a.undo.len(), undo + 1);
    // The keys go on from there, into the other curve at the end.
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.sound.param, HEAD + last);
    press(&mut a, "Ctrl+Right")?;
    press(&mut a, "Up")?;
    draw(&mut a, 1440., 900.)?;
    press(&mut a, "Shift+Up")?;
    draw(&mut a, 1440., 900.)?;
    assert!((module(&a).params[HEAD + last + 1] - 0.6).abs() < 1e-4);
    for _ in last + 1..POINTS {
        press(&mut a, "Ctrl+Right")?;
        draw(&mut a, 1440., 900.)?;
    }
    assert_eq!((a.sound.param, a.sound.set), (HEAD + POINTS, POINTS / EACH));
    press(&mut a, "Down")?;
    assert_eq!(module(&a).params[HEAD + POINTS], -0.5);
    // Drawing goes to the curve whose points are shown. Undo takes it back.
    draw(&mut a, 1440., 900.)?;
    let (x, y) = at(0.99, 0.5);
    a.press(x, y)?;
    a.release()?;
    let p = &module(&a).params[HEAD..];
    assert!(p[POINTS - 1] == 0. && p[POINTS * 2 - 1] < -8.);
    a.action(Undo)?;
    assert_eq!(module(&a).params[HEAD + POINTS * 2 - 1], 0.);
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
                press(&mut a, "Shift+Right")?;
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
    // The last card, which is that of the last insert, lies wholly in view.
    let inserts = a.now.session.tracks[0].lane.chain.len();
    assert!(inserts > 0);
    find(&a, ToggleFx(inserts - 1));
    // The power key of the last module works, one card after the other back.
    for _ in 0..inserts {
        if !a.hits.iter().any(|h| h.action == Device(Part::Power(19))) {
            press(&mut a, "Shift+Left")?;
            draw(&mut a, 1160., 740.)?;
        }
    }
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
    store(&dir, 5, &(Patch::preset(0), Default::default()))?;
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
    a.viewer.wanted = Some((Place::Track(0), Default::default(), module(&a).id));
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

/// The spectrum of another track behind the curve is only looked at: nothing
/// of the project changes, and it goes when it has been stepped through.
#[test]
fn the_equalizer_shows_another_track_behind_its_curve() -> Result<()> {
    let mut a = studio(&[Kind::EqPlus, Kind::Gain])?;
    a.now.session.tracks[1].lane.sound = patch(&[Kind::Tone]);
    a.now.session.tracks[1].lane.name = "Other".into();
    for t in &mut a.now.session.tracks {
        t.lane.chain.clear();
    }
    a.open_device(0)?;
    draw(&mut a, 1440., 900.)?;
    let dir = tempfile::tempdir()?;
    let saved = |a: &Studio, name: &str| -> Result<Vec<u8>> {
        let path = dir.path().join(name);
        a.now.session.save(&path, false)?;
        Ok(std::fs::read(path)?)
    };
    let before = saved(&a, "before.tcs")?;
    let row = labelled(&a, "Reference");
    assert_eq!(a.panel.tools[row].value, "None");
    a.adjust(row, 1)?;
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.panel.tools[labelled(&a, "Reference")].value, "Other");
    a.live.desk = Some(vec![]);
    a.action(Play)?;
    let mut out = a.live.desk.as_mut().unwrap().pop().unwrap();
    play(&mut a, &mut out, 60)?;
    let o = a.viewer.other.as_ref().unwrap();
    let level = |lo, hi| o.spectrum.level(0, lo, hi, false);
    assert!(level(980., 1020.) > level(3000., 9000.) + 40.);
    draw(&mut a, 1440., 900.)?;
    a.action(Play)?;
    assert!(saved(&a, "after.tcs")? == before);
    // Back to none, and other devices do not have it.
    a.adjust(labelled(&a, "Reference"), -1)?;
    assert!(a.viewer.other.is_none());
    a.adjust(labelled(&a, "Reference"), 1)?;
    a.open_device(1)?;
    draw(&mut a, 1440., 900.)?;
    assert!(!a.panel.tools.iter().any(|t| t.label.contains("Reference")));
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
    press(&mut a, "Up")?;
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!(effects(&a).modules[0].params[at], 0.);
    // The Devices tab is about the track, and so are the pages after it.
    a.action(Action::Tab(Tab::Devices))?;
    draw(&mut a, 1440., 900.)?;
    assert_eq!(a.viewer.shown[0].module.kind, Kind::Gain);
    // The list of devices takes some of the room for the cards. They draw in a
    // little for that, so all of them are in view and nothing has to scroll.
    let scroll = |h: &Hit| matches!(h.action, Device(Part::Scroll(_)));
    assert!(!a.hits.iter().any(scroll));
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

/// The simulated output plays on, with a frame drawn after every callback.
fn play(a: &mut Studio, out: &mut audio::simulated::Output, blocks: usize) -> Result<()> {
    for _ in 0..blocks {
        out.play(512, Instant::now());
        draw(a, 1440., 900.)?;
    }
    Ok(())
}
fn begin(a: &mut Studio) -> Result<audio::simulated::Output> {
    a.looping = false;
    a.cursor = 0;
    let (p, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.live.base = Some(a.now.session.clone());
    a.play = Some(p);
    out.settle();
    Ok(out)
}
fn curve(a: &Studio, owner: Owner, m: &Module, n: usize) -> Vec<auto::Point> {
    auto::points(&a.now.session, owner, &address(m, n)).unwrap_or_default()
}

/// A band dragged on the graph, a turned control and the arrow keys all write
/// curves, and the settings themselves stay where they were.
#[test]
fn a_hand_on_the_graph_writes_curves_in_every_mode() -> Result<()> {
    for (bus, mode) in [(false, 1), (false, 2), (true, 3)] {
        let mut a = studio(&[Kind::EqPlus])?;
        if bus {
            a.now.session.tracks[0].lane.sound = Patch::default();
            a.now.session.routing.add("Group")?;
            a.now.session.routing.buses[0].effects = patch(&[Kind::EqPlus]);
            a.adjust(3, 1)?;
            draw(&mut a, 1440., 900.)?;
            assert!(matches!(a.sound_place(), Place::Bus(0)));
        }
        let owner = a.sound_owner();
        press(&mut a, "Insert")?;
        draw(&mut a, 1440., 900.)?;
        let m = module(&a).clone();
        let gain = eq::HEAD + 2;
        assert!(m.params[eq::HEAD] == 1. && m.params[gain] == 0.);
        let mut out = begin(&mut a)?;
        a.envelope.mode = mode;
        if mode == 3 {
            // Writing takes the curve on show with it.
            a.envelope.bus = Some(1);
            a.envelope.param = address(&m, gain);
        }
        play(&mut a, &mut out, 4)?;
        let undo = a.undo.len();
        let (x, y) = middle(find(&a, Device(Part::Handle(0))));
        a.press(x, y)?;
        for k in 1..=10 {
            a.motion(x, y - k as f32 * 4.);
            play(&mut a, &mut out, 4)?;
        }
        // The graph follows the hand, and the setting has not moved.
        let shown = a.viewer.shown[0].module.params[gain];
        assert!(shown > 2., "{mode}: {shown}");
        assert_eq!(module(&a).params, m.params);
        let moved = find(&a, Device(Part::Handle(0)));
        assert!((middle(moved).1 - (y - 40.)).abs() < 3., "{mode}");
        a.release()?;
        play(&mut a, &mut out, 4)?;
        assert_eq!(a.envelope_writing(), mode != 1, "{mode}");
        let written = curve(&a, owner, &m, gain);
        assert!(written.len() > 3, "{mode}: {written:?}");
        let most = written.iter().fold(0f32, |m, p| m.max(p.value));
        let top = m.kind.specs()[gain].norm(shown);
        assert!((most - top).abs() < 0.01, "{mode}: {most} {top}");
        // The pointer went straight up, so the frequency has no curve.
        assert!(curve(&a, owner, &m, gain - 1).is_empty());
        // A sideways drag writes that, and only that.
        let (x, y) = middle(find(&a, Device(Part::Handle(0))));
        let before = curve(&a, owner, &m, gain).len();
        a.press(x, y)?;
        for k in 1..=6 {
            a.motion(x + k as f32 * 12., y);
            play(&mut a, &mut out, 2)?;
        }
        a.release()?;
        assert!(!curve(&a, owner, &m, gain - 1).is_empty(), "{mode}");
        if mode == 1 {
            assert_eq!(curve(&a, owner, &m, gain).len(), before);
        }
        // Keys and the controls beside the graph write as well.
        play(&mut a, &mut out, 60)?;
        press(&mut a, "+")?;
        play(&mut a, &mut out, 2)?;
        assert!(!curve(&a, owner, &m, eq::HEAD + 3).is_empty(), "{mode}");
        let output = labelled(&a, "Output");
        a.adjust(output, 1)?;
        play(&mut a, &mut out, 2)?;
        let n = param(&m, a.sound.set, output - FIXED).unwrap();
        assert!(!curve(&a, owner, &m, n).is_empty(), "{mode}");
        assert_eq!(module(&a).params, m.params);
        // A setting the device is built from is no curve: an ordinary edit.
        a.action(Play)?;
        assert!(a.play.is_none());
        assert!(a.undo.len() > undo);
        // Once stopped, the graph shows the curve where the playhead is.
        let v = auto::value(&curve(&a, owner, &m, gain), a.cursor).unwrap();
        draw(&mut a, 1440., 900.)?;
        let shown = a.viewer.shown[0].module.params[gain];
        assert!((m.kind.specs()[gain].value(v) - shown).abs() < 0.02);
    }
    Ok(())
}

/// Knobs may be turned over a performance only while their moves are written.
#[test]
fn the_graph_writes_over_a_performance_and_edits_wait() -> Result<()> {
    let mut a = studio(&[Kind::EqPlus])?;
    press(&mut a, "Insert")?;
    let mut out = begin(&mut a)?;
    play(&mut a, &mut out, 2)?;
    a.live.running = true;
    let (x, y) = middle(find(&a, Device(Part::Handle(0))));
    assert!(a.press(x, y).is_err());
    assert!(press(&mut a, "Up").is_err());
    a.envelope.mode = 2;
    a.press(x, y)?;
    a.motion(x, y - 30.);
    play(&mut a, &mut out, 4)?;
    a.release()?;
    press(&mut a, "Up")?;
    let m = module(&a).clone();
    assert!(!curve(&a, a.sound_owner(), &m, eq::HEAD + 2).is_empty());
    // A new band is an edit.
    let plot = find(&a, Device(Part::Plot));
    assert!(a.press(plot.x + 5., plot.y + 5.).is_err());
    assert!(press(&mut a, "Insert").is_err());
    a.live.running = false;
    Ok(())
}

#[test]
fn every_control_of_the_page_leads_to_its_curve_or_says_why_not() -> Result<()> {
    let mut a = studio(&[Kind::TruePeak])?;
    a.now.session.routing.add("Group")?;
    a.now.session.routing.buses[0].effects = patch(&[Kind::Gain, Kind::DeEsser]);
    for (bus, kind) in [(false, Kind::TruePeak), (true, Kind::DeEsser)] {
        a.open_device(0)?;
        draw(&mut a, 1440., 900.)?;
        if bus {
            a.adjust(3, 1)?;
            a.sound.module = 1;
        }
        let owner = a.sound_owner();
        assert_eq!(bus, matches!(owner, Owner::Bus(_)));
        let mut seen = 0;
        for n in 0..kind.specs().len() {
            a.action(Action::Tab(Tab::Tools(6)))?;
            draw(&mut a, 1440., 900.)?;
            let m = module(&a).clone();
            assert_eq!(m.kind, kind);
            let i = FIXED + n;
            let h = find(&a, Tool(i));
            let (x, y) = middle(h);
            if m.settled(n) {
                a.panel.focus = Some(i);
                let why = press(&mut a, "A").unwrap_err().to_string();
                assert!(why.contains("cannot move while playing"), "{why}");
                // The list of parameters shows it with the same answer.
                a.action(Auto(envelope::Part::Focused)).unwrap_err();
                continue;
            }
            seen += 1;
            if n % 2 == 0 {
                a.panel.focus = Some(i);
                press(&mut a, "A")?;
            } else {
                a.modifiers(false, false, true);
                a.press(x, y)?;
                a.release()?;
                a.modifiers(false, false, false);
            }
            assert_eq!(a.tab, Tab::Tools(10));
            assert_eq!(a.envelope.param, address(&m, n));
            assert!(auto::points(&a.now.session, owner, &address(&m, n)).is_some());
        }
        assert!(seen > 2);
    }
    // Without a focus, A takes the chosen point of the graph.
    let mut a = studio(&[Kind::EqPlus])?;
    press(&mut a, "Ctrl+Right")?;
    press(&mut a, "A")?;
    let m = a.now.session.tracks[0].lane.sound.modules[0].clone();
    assert_eq!(a.envelope.param, address(&m, eq::HEAD + eq::EACH + 2));
    // And Alt+click takes any other.
    a.open_device(0)?;
    draw(&mut a, 1440., 900.)?;
    let (x, y) = middle(find(&a, Device(Part::Handle(3))));
    a.modifiers(false, false, true);
    a.press(x, y)?;
    a.modifiers(false, false, false);
    assert_eq!(a.envelope.param, address(&m, eq::HEAD + 3 * eq::EACH + 2));
    Ok(())
}

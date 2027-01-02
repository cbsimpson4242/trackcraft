// SPDX-License-Identifier: GPL-3.0-or-later
//! The stretch page as it is used: by keys, by pointer and by name, for clips
//! and for events, and what waits until its audio is ready.
use super::super::{commands::Context as Place, shell_tests::*};
use super::*;
use crate::session::takes::Place as At;
use std::time::Duration;

const BEAT: u64 = 24_000;

/// Three tracks with four beats of hits each, and the first in the editor.
fn studio() -> Result<Studio> {
    let sound = |name: &str| {
        session::create(name.into(), |w| {
            for i in 0..4 * BEAT {
                let t = (i % BEAT) as f32 / RATE as f32;
                let hit = (std::f32::consts::TAU * 220. * t).sin() * (-9. * t).exp() * 0.7;
                w.write_sample(hit)?;
                w.write_sample(hit * 0.8)?;
            }
            Ok(())
        })
    };
    let s = Session {
        master: 1.,
        bpm: 120.into(),
        tracks: vec![sound("One")?, sound("Two")?, sound("Three")?],
        ..Session::default()
    };
    let mut a = Studio::from_session(s, "Stretch".into());
    a.action(Tab(super::super::Tab::Notes))?;
    settle(&mut a)?;
    Ok(a)
}
fn settle(a: &mut Studio) -> Result<()> {
    for _ in 0..30_000 {
        a.tick()?;
        if !a.wave_active() && !a.events_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!a.wave_active() && !a.events_active());
    a.tick()?;
    see(a);
    Ok(())
}
fn tap(a: &mut Studio, k: &str) -> Result<()> {
    key(a, k)?;
    a.key_up(None)?;
    settle(a)
}
fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))?;
    settle(a)
}
fn clip(a: &Studio, i: usize) -> Audio {
    a.now.session.tracks[i].lane.clips[0].clone()
}
fn style(a: &Studio, i: usize) -> Style {
    a.now.session.warp_of(&clip(a, i)).unwrap().style()
}
/// Click what a command is drawn as. Settings have an arrow for each way.
fn click(a: &mut Studio, id: &str) -> Result<()> {
    see(a);
    let want = Action::Command(commands::index(id) as u16);
    let arrow = Action::Step(commands::index(id) as u16);
    let h = *a
        .hits
        .iter()
        .rev()
        .find(|h| h.action == want || h.action == arrow)
        .context(id.to_string())?;
    a.press(h.x + h.w / 2., h.y + h.h / 2.)?;
    a.release()?;
    settle(a)
}

#[test]
fn every_mode_and_setting_has_a_name_a_line_and_commands() {
    let mut lines: Vec<&str> = Mode::ALL.iter().map(|m| m.about()).collect();
    // One line that fits beside the name of the mode.
    assert!(lines.iter().all(|l| l.len() > 15 && l.len() < 36));
    lines.sort_unstable();
    lines.dedup();
    assert_eq!(lines.len(), Mode::ALL.len());
    // And more at the foot of the page, in two lines at the most.
    let mut more: Vec<&str> = Mode::ALL.iter().map(|m| Row::Mode(*m).about()).collect();
    assert!(more.iter().all(|l| l.len() > 40 && l.len() < 76));
    more.sort_unstable();
    more.dedup();
    assert_eq!(more.len(), Mode::ALL.len());
    let all = &commands::registry().list;
    let named = |id: &str| {
        let c = &all[commands::index(id)];
        assert!(!c.name.is_empty() && !c.about.is_empty());
        assert_eq!(c.context, Place::Global);
        // Nearly every key is taken. These have none, but can be given one.
        assert!(c.defaults.is_empty(), "{id}");
    };
    for m in Mode::ALL {
        named(mode_id(m));
        let mut own = Setting::of(m).to_vec();
        assert!(Setting::main(m).is_none_or(|s| own.contains(&s)));
        own.dedup();
        assert_eq!(own.len(), Setting::of(m).len());
    }
    for s in Setting::ALL {
        named(s.id());
        named(&format!("{}.lower", s.id()));
        assert!(Mode::ALL.iter().any(|m| Setting::of(*m).contains(&s)));
    }
    let mut signs = Mode::ALL.map(sign).to_vec();
    signs.sort_unstable();
    signs.dedup();
    assert_eq!(signs.len(), Mode::ALL.len());
}

#[test]
fn the_page_lists_every_mode_and_only_the_settings_of_one() -> Result<()> {
    let mut a = studio()?;
    run(&mut a, "stretch.page")?;
    assert!(a.stretch_focus() && a.layers()[0] == Place::Stretch);
    let original = clip(&a, 0);
    for mode in Mode::ALL {
        click(&mut a, mode_id(mode))?;
        assert_eq!(style(&a, 0).mode, mode);
        let rows = a.stretch_rows();
        let own: Vec<_> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Setting(s) => Some(*s),
                _ => None,
            })
            .collect();
        assert_eq!(own, Setting::of(mode));
        assert_eq!(rows.len(), 9 + own.len() + 1);
        // Every one does something, both ways, by pointer.
        for s in own {
            let value = |a: &Studio| s.value(&a.stretch_map().unwrap());
            let before = value(&a);
            click(&mut a, s.id())?;
            let up = value(&a);
            click(&mut a, &format!("{}.lower", s.id()))?;
            assert!(
                up != before || value(&a) != before,
                "{mode:?} {s:?}: {before}"
            );
        }
        // Others say which mode has them.
        for s in Setting::ALL
            .iter()
            .filter(|s| !Setting::of(mode).contains(s))
        {
            let why = run(&mut a, s.id()).unwrap_err().to_string();
            assert!(why == s.needs() && why.contains("Choose"), "{why}");
        }
    }
    while !a.undo.is_empty() {
        a.action(Undo)?;
    }
    assert_eq!(clip(&a, 0), original);
    Ok(())
}

#[test]
fn keys_do_all_that_the_pointer_does() -> Result<()> {
    let mut a = studio()?;
    run(&mut a, "stretch.page")?;
    // It begins on the mode of the clip.
    assert_eq!(a.stretch_row(), 0);
    let to = |a: &mut Studio, row: Row| -> Result<()> {
        while a.stretch_rows()[a.stretch_row()] != row {
            tap(a, "Down")?;
        }
        Ok(())
    };
    to(&mut a, Row::Mode(Mode::Cycle))?;
    // Sideways a mode is not taken by mistake.
    tap(&mut a, "Right")?;
    assert!(clip(&a, 0).elastic.is_none());
    tap(&mut a, "Enter")?;
    assert_eq!(style(&a, 0).mode, Mode::Cycle);
    to(&mut a, Row::Setting(Setting::Length))?;
    tap(&mut a, "Right")?;
    assert_eq!(style(&a, 0).cycle.length, 425);
    tap(&mut a, "Left")?;
    tap(&mut a, "Left")?;
    assert_eq!(style(&a, 0).cycle.length, 375);
    to(&mut a, Row::Setting(Setting::Note))?;
    tap(&mut a, "Enter")?;
    // 37.5 ms are 26.7 Hz, a little less than the lowest A of a piano.
    assert_eq!(style(&a, 0).cycle.note, Some(20));
    tap(&mut a, "Right")?;
    assert_eq!(style(&a, 0).cycle.note, Some(21));
    to(&mut a, Row::Setting(Setting::Follow))?;
    tap(&mut a, "Right")?;
    assert!(style(&a, 0).cycle.follow);
    tap(&mut a, "Up")?;
    assert_eq!(
        a.stretch_rows()[a.stretch_row()],
        Row::Setting(Setting::Blend)
    );
    tap(&mut a, "Left")?;
    assert_eq!(style(&a, 0).cycle.blend, 20);
    // Undo still works from here, and the editor below keeps its other keys.
    tap(&mut a, "Ctrl+Z")?;
    assert_eq!(style(&a, 0).cycle.blend, 25);
    tap(&mut a, "Esc")?;
    assert!(!a.stretch_shown());
    assert_eq!(a.layers()[0], Place::Audio);
    // The one key of the editor steps through the modes, and says what for.
    tap(&mut a, "M")?;
    assert_eq!(style(&a, 0).mode, Mode::Hits);
    assert!(a.status.contains("Drums"), "{}", a.status);
    tap(&mut a, "A")?;
    assert_eq!(style(&a, 0).cutting.after, After::Hold);
    Ok(())
}

#[test]
fn all_selected_clips_change_in_one_step() -> Result<()> {
    let mut a = studio()?;
    a.pick_clips(vec![(0, 0), (1, 0), (2, 0)]);
    let steps = a.undo.len();
    assert_eq!(a.stretch_scope(), "3 clips");
    run(&mut a, "stretch.mode-light")?;
    assert!((0..3).all(|i| style(&a, i).mode == Mode::Light));
    assert!(a.status.starts_with("3 clips: Light"), "{}", a.status);
    assert_eq!(a.undo.len(), steps + 1);
    // A setting goes to those that have it.
    a.pick_clips(vec![(1, 0)]);
    run(&mut a, "stretch.mode-hits")?;
    a.pick_clips(vec![(1, 0), (0, 0), (2, 0)]);
    a.show_track(1)?;
    a.pick_clips(vec![(0, 0), (1, 0), (2, 0)]);
    assert_eq!(a.stretch_map().unwrap().style().mode, Mode::Hits);
    run(&mut a, "stretch.keep.lower")?;
    assert_eq!(style(&a, 1).cutting.keep, 95);
    assert_eq!(style(&a, 0).cutting.keep, 100);
    a.action(Undo)?;
    a.action(Undo)?;
    a.action(Undo)?;
    assert!((0..3).all(|i| clip(&a, i).elastic.is_none()));
    Ok(())
}

#[test]
fn chosen_events_change_together() -> Result<()> {
    let mut a = studio()?;
    let p = &session::stretch::Progress::default();
    let place = At::Clip(0);
    a.now.session.edit_events(0, place, &[], &Op::Open, p)?;
    let zero = clip(&a, 0).offset;
    let cut = Op::Split((1..4).map(|k| zero + k * BEAT).collect(), None);
    a.now.session.edit_events(0, place, &[0], &cut, p)?;
    a.rebuild()?;
    settle(&mut a)?;
    assert!(a.events_shown());
    let modes = |a: &Studio| -> Vec<_> {
        let c = clip(a, 0);
        let all = c.events().unwrap().iter();
        all.map(|e| e.elastic.as_ref().map(|w| w.style().mode))
            .collect()
    };
    a.events_command(events::Key::Edge(false))?;
    a.events_command(events::Key::Pick(1))?;
    a.events_command(events::Key::Extend(1))?;
    settle(&mut a)?;
    assert_eq!(a.stretch_scope(), "2 events");
    // From the key beside the mode.
    click(&mut a, "stretch.page")?;
    assert!(a.stretch_shown());
    click(&mut a, "stretch.mode-voice")?;
    assert_eq!(a.status.matches("undo").count(), 1, "{}", a.status);
    let now = modes(&a);
    assert_eq!(now.iter().filter(|m| **m == Some(Mode::Voice)).count(), 2);
    assert_eq!(now.iter().filter(|m| m.is_none()).count(), 2);
    click(&mut a, "stretch.formant")?;
    let c = clip(&a, 0);
    let moved = |e: &&Audio| e.elastic.as_ref().is_some_and(|w| w.formant() == 100);
    assert_eq!(c.events().unwrap().iter().filter(moved).count(), 2);
    assert_eq!(mode_of(&c), Some(Ok(Mode::Voice)));
    Ok(())
}

/// The value between the arrows lists what it can be.
#[test]
fn a_value_of_the_page_is_chosen_from_its_list() -> Result<()> {
    let mut a = studio()?;
    run(&mut a, "stretch.page")?;
    see(&mut a);
    let value = Action::Command(commands::index("stretch.usual") as u16);
    let h = *a.hits.iter().rev().find(|h| h.action == value).unwrap();
    a.press(h.x + h.w / 2., h.y + h.h / 2.)?;
    a.release()?;
    let c = a.desk.choices.as_ref().context("no list")?;
    assert_eq!(c.rows.len(), Mode::ALL.len());
    assert_eq!(a.now.session.stretching, None);
    a.type_text("mix")?;
    tap(&mut a, "Enter")?;
    assert_eq!(a.now.session.stretching, Some(Mode::Mix));
    Ok(())
}

#[test]
fn a_project_has_a_mode_for_new_clips() -> Result<()> {
    let mut a = studio()?;
    run(&mut a, "stretch.page")?;
    for _ in 0..4 {
        click(&mut a, "stretch.usual")?;
    }
    assert_eq!(a.now.session.stretching, Some(Mode::Mix));
    assert!(a.status.contains("Mix"), "{}", a.status);
    // Clips on show say so, and the first edit that stretches one uses it.
    assert_eq!(a.stretch_map().unwrap().style().mode, Mode::Mix);
    a.wave_warp(Edit::Length(5 * BEAT), "Stretching", "Longer")?;
    settle(&mut a)?;
    assert_eq!(clip(&a, 0).elastic.unwrap().style().mode, Mode::Mix);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    a.now.session.save(&path, false)?;
    assert_eq!(Session::open(&path)?.stretching, Some(Mode::Mix));
    a.action(Undo)?;
    for _ in 0..4 {
        click(&mut a, "stretch.usual.lower")?;
    }
    assert_eq!(a.now.session.stretching, None);
    Ok(())
}

#[test]
fn a_clip_is_marked_and_plays_as_before_until_its_audio_is_ready() -> Result<()> {
    let mut a = studio()?;
    a.wave.patience = Duration::ZERO;
    let before = clip(&a, 0);
    a.pick_clips(vec![(0, 0), (1, 0)]);
    a.perform(commands::index("stretch.mode-mix"))?;
    assert!(a.wave.working());
    assert!(a.wave.waits(0, &clip(&a, 0)) && a.wave.waits(1, &clip(&a, 1)));
    assert!(!a.wave.waits(2, &clip(&a, 2)));
    assert_eq!(clip(&a, 0), before);
    // What writes a file goes on after that, with the new audio.
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("late.tcs");
    let to = file.clone();
    let later = move |a: &mut Studio| a.now.session.save(&to, false);
    assert!(a.stretch_first(later)? && a.stretch_waits());
    assert!(!file.exists());
    let again = a.stretch_first(|_| Ok(())).unwrap_err().to_string();
    assert!(again.contains("already"));
    see(&mut a);
    settle(&mut a)?;
    assert!(!a.stretch_waits() && !a.wave.waits(0, &clip(&a, 0)));
    let late = Session::open(&file)?;
    let mode = |c: &Audio| c.elastic.as_ref().map(|w| w.style().mode);
    assert_eq!(mode(&late.tracks[1].lane.clips[0]), Some(Mode::Mix));
    // With nothing under way nothing waits.
    assert!(!a.stretch_first(|_| Ok(()))?);
    // An export and a bounce ask for that, and Esc lets go of both.
    a.pick_clips(vec![(0, 0)]);
    for go in [
        (|a| a.action(Export)) as fn(&mut Studio) -> Result<()>,
        Studio::bounce_track,
    ] {
        let now = clip(&a, 0);
        a.perform(commands::index("stretch.mode-voice"))?;
        assert!(a.wave.working());
        go(&mut a)?;
        assert!(a.stretch_waits() && !a.busy(), "{}", a.status);
        a.wave_command(clip::Key::Escape)?;
        assert!(!a.stretch_waits());
        settle(&mut a)?;
        assert_eq!(clip(&a, 0), now);
        assert!(!a.busy());
    }
    Ok(())
}

#[test]
fn the_page_fits_at_every_size() -> Result<()> {
    for size in [(1160, 740), (1440, 900), (1920, 1080)] {
        let mut a = studio()?;
        run(&mut a, "stretch.page")?;
        run(&mut a, "stretch.mode-cycle")?;
        // Even the last row can be reached, and lies inside.
        while a.stretch_rows()[a.stretch_row()] != Row::Usual {
            tap(&mut a, "Down")?;
        }
        look(&mut a, size);
        let usual = Action::Command(commands::index("stretch.usual") as u16);
        let h = a
            .hits
            .iter()
            .find(|h| h.action == usual)
            .context("no row")?;
        assert!(h.x + h.w <= size.0 as f32 && h.y + h.h <= size.1 as f32);
        for id in ["stretch.close", "stretch.page"] {
            let want = Action::Command(commands::index(id) as u16);
            assert!(a.hits.iter().any(|h| h.action == want), "{id}");
        }
    }
    Ok(())
}

#[test]
fn the_page_and_the_marks_are_legible_in_every_theme_and_scale() -> Result<()> {
    use crate::{
        paint::audit,
        theme::{self, Theme},
    };
    let fonts = fonts();
    let (mut poor, mut count) = (vec![], 0);
    for theme in Theme::ALL {
        for (contrast, scale) in [(0, 1.), (3, 1.), (0, 1.5)] {
            let mut a = studio()?;
            a.dress(theme, contrast);
            run(&mut a, "stretch.page")?;
            let mut draw = |a: &mut Studio, what: &str| {
                let (w, h) = (1440. * scale, 900. * scale);
                let mut surface =
                    skia_safe::surfaces::raster_n32_premul((w as i32, h as i32)).unwrap();
                surface.canvas().scale((scale, scale));
                let mut hits = vec![];
                audit::begin();
                let mut d = crate::paint::Draw {
                    canvas: surface.canvas(),
                    fonts: &fonts,
                    hits: &mut hits,
                    sx: scale,
                    sy: scale,
                };
                crate::workspace::draw(&mut d, &a.view(), 1440., 900.);
                a.hits = hits;
                let mut seen = vec![];
                for (text, color, r) in audit::end() {
                    count += 1;
                    if color != theme::FAINT && r < 4.5 {
                        poor.push(format!(
                            "{r:.2} {theme:?} {contrast} {scale} {what}: {text}"
                        ));
                    }
                    seen.push(text);
                }
                seen
            };
            for mode in Mode::ALL {
                run(&mut a, mode_id(mode))?;
                let seen = draw(&mut a, mode.name());
                // Whole lines, whatever the scale.
                for m in Mode::ALL {
                    assert!(seen.iter().any(|t| t == m.about()), "{scale} {}", m.about());
                }
            }
            // Nothing lies over anything else on the page.
            let mut ids = vec!["stretch.close".to_string(), "stretch.page".into()];
            for row in a.stretch_rows() {
                ids.push(row.id().into());
                if !matches!(row, Row::Mode(_)) {
                    ids.push(format!("{}.lower", row.id()));
                }
            }
            let ids: Vec<Action> = ids
                .iter()
                .map(|i| Action::Command(commands::index(i) as u16))
                .collect();
            let own = |h: &&Hit| ids.contains(&h.action);
            let all: Vec<&Hit> = a.hits.iter().filter(own).collect();
            assert!(all.len() > Mode::ALL.len() + 6);
            for (i, x) in all.iter().enumerate() {
                for y in &all[i + 1..] {
                    let apart = x.x + x.w <= y.x + 0.1 || y.x + y.w <= x.x + 0.1;
                    let apart = apart || x.y + x.h <= y.y + 0.1 || y.y + y.h <= x.y + 0.1;
                    assert!(apart, "{x:?} {y:?}");
                }
            }
            a.wave.patience = Duration::ZERO;
            a.perform(commands::index("stretch.mode-mix"))?;
            assert!(a.wave.waits(0, &clip(&a, 0)));
            let seen = draw(&mut a, "waiting");
            assert!(seen.iter().any(|t| t.starts_with("Stretching")), "{seen:?}");
            settle(&mut a)?;
        }
    }
    poor.sort();
    poor.dedup();
    assert!(count > 5_000 && poor.is_empty(), "{count}: {poor:#?}");
    Ok(())
}

#[test]
fn a_long_name_leaves_room_for_the_sign_of_the_mode() -> Result<()> {
    let fonts = fonts();
    let mut a = studio()?;
    a.now.session.tracks[0].lane.name = "A name of many words ".repeat(20);
    run(&mut a, "stretch.mode-cycle")?;
    let mut hits = vec![];
    let mut surface = skia_safe::surfaces::raster_n32_premul((1440, 900)).unwrap();
    let mut d = crate::paint::Draw {
        canvas: surface.canvas(),
        fonts: &fonts,
        hits: &mut hits,
        sx: 1.,
        sy: 1.,
    };
    crate::paint::audit::begin();
    crate::workspace::draw(&mut d, &a.view(), 1440., 900.);
    let seen = crate::paint::audit::end();
    assert!(seen.iter().any(|t| t.0 == sign(Mode::Cycle)));
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What the shell looks like: everything in place, nothing cut off or covered,
//! and states that can be told apart, at several sizes.
use super::{
    arrange::Part as Lane, inspector::Part as Side, layout::Kind, mixer::Part as Desk,
    projects::Part as Row, shell_tests::*, *,
};
use skia_safe::{Bitmap, Color};

const ALL: [(u32, u32); 3] = [(1160, 740), (1440, 900), (1920, 1080)];

/// A song with nested folders, buses, markers and two more projects beside it.
fn stage() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.pick_tracks(vec![1, 2, 4]);
    a.group_tracks()?;
    a.pick_tracks(vec![2, 3]);
    a.group_tracks()?;
    a.now.session.routing.add("Echo")?;
    a.show_track(0)?;
    for bar in [0, 2, 5] {
        a.cursor = bar * 96_000;
        a.flag_add()?;
    }
    a.action(New)?;
    a.title = "A song with quite a long name for its tab".into();
    a.action(Mute(0)).unwrap_err();
    a.flag_add()?;
    a.action(New)?;
    a.tab_show(0)?;
    Ok(a)
}
fn at(b: &Bitmap, x: f32, y: f32) -> Color {
    b.get_color((x as i32, y as i32))
}
fn apart(a: &Hit, b: &Hit) -> bool {
    a.x + a.w <= b.x + 0.1
        || b.x + b.w <= a.x + 0.1
        || a.y + a.h <= b.y + 0.1
        || b.y + b.h <= a.y + 0.1
}
/// Everything that can be pointed at lies inside the window and can be hit.
fn inside(a: &Studio, (w, h): (u32, u32)) {
    for x in &a.hits {
        assert!(x.x >= -0.1 && x.y >= -0.1, "{x:?}");
        assert!(x.x + x.w <= w as f32 + 0.1, "{x:?}");
        assert!(x.y + x.h <= h as f32 + 0.1, "{x:?}");
    }
}
fn spread(a: &Studio, wanted: impl Fn(Action) -> bool) -> Vec<Hit> {
    let all: Vec<Hit> = a
        .hits
        .iter()
        .filter(|h| wanted(h.action))
        .copied()
        .collect();
    for (i, x) in all.iter().enumerate() {
        for y in &all[i + 1..] {
            assert!(apart(x, y), "{x:?} covers {y:?}");
        }
    }
    all
}

#[test]
fn tabs_and_layouts_have_room_beside_each_other() -> Result<()> {
    for size in ALL {
        let mut a = stage()?;
        let b = look(&mut a, size);
        inside(&a, size);
        let tabs = spread(&a, |x| {
            matches!(x, Action::Project(Row::Tab(_) | Row::New | Row::Recent))
        });
        assert_eq!(tabs.len(), 5);
        let buttons = spread(&a, |x| matches!(x, Action::Command(_)));
        assert!(buttons.len() >= 3);
        // The tab on show is lighter and has a line on top.
        let (one, two) = (tabs[0], tabs[1]);
        let line = at(&b, one.x + one.w / 2., 3.5);
        assert!(line.r() > 180 && line.g() < 100, "{line:?}");
        assert!(at(&b, one.x + 5., 20.).r() > at(&b, two.x + 5., 20.).r());
        // Closing one is a target of its own, on top of the tab.
        let close = find(&a, Action::Project(Row::Close(1)));
        let hit = a.hit(close.x + 5., close.y + 9.).unwrap();
        assert_eq!(hit.action, Action::Project(Row::Close(1)));
        // Even the most tabs that can be open still have a name and a cross.
        while a.tab_count() < projects::MOST_TABS {
            a.action(New)?;
            a.flag_add()?;
        }
        look(&mut a, size);
        inside(&a, size);
        let tabs = spread(&a, |x| matches!(x, Action::Project(Row::Tab(_))));
        assert!(tabs.len() == projects::MOST_TABS && tabs[0].w > 45.);
    }
    Ok(())
}

#[test]
fn folders_and_rows_line_up_open_and_folded() -> Result<()> {
    for size in ALL {
        let mut a = stage()?;
        for id in [1, 2] {
            a.now.session.folder_mut(id).unwrap().look.color = 3 * u32::from(id);
        }
        let open = look(&mut a, size);
        inside(&a, size);
        let heads = |x| matches!(x, Select(_) | Action::Arrange(Lane::Folder(_)));
        let rows = spread(&a, heads);
        assert!(rows.len() >= 6, "{} rows", rows.len());
        let field = find(&a, Action::Arrange(Lane::Field));
        assert!(rows
            .iter()
            .all(|r| r.y >= field.y && r.y + r.h <= field.y + field.h + 0.1));
        // The band of a folder runs along the names of everything in it.
        let kick = find(&a, Select(1));
        let own = at(&open, kick.x + 2., kick.y + 8.);
        let plain = at(&open, find(&a, Select(0)).x + 60., kick.y + 8.);
        assert_ne!(own, plain);
        // Folded, its row shows the clips inside as thin lines.
        a.fold_all()?;
        let shut = look(&mut a, size);
        inside(&a, size);
        assert_eq!(
            spread(&a, heads).len(),
            4 + usize::from(a.arrange.rows.len() > 4)
        );
        let folder = find(&a, Action::Arrange(Lane::Folder(1)));
        let lane = |frame: u64| field.x + (frame as f32 / a.span as f32) * field.w;
        let (busy, idle) = (lane(3 * 96_000 + 9_000), lane(4_000));
        let lit = |x: f32| {
            let column = folder.y as i32 + 3..(folder.y + folder.h) as i32 - 4;
            let hot = |y: &i32| {
                let c = shut.get_color((x as i32, *y));
                c.r().max(c.g()).max(c.b()) > 70
            };
            column.filter(hot).count()
        };
        assert!(lit(busy) > lit(idle) + 4, "{} {}", lit(busy), lit(idle));
        // Markers show their names in the ruler.
        let flags = spread(&a, |x| matches!(x, Action::Arrange(Lane::Flag(_))));
        assert_eq!(flags.len(), 3);
        assert!(flags.iter().all(|f| f.w > 20. && f.y + f.h <= field.y));
    }
    Ok(())
}

#[test]
fn the_inspector_shows_scrolls_and_makes_room() -> Result<()> {
    for size in ALL {
        let mut a = stage()?;
        a.pick_clips(vec![(1, 0), (1, 1), (2, 0)]);
        look(&mut a, size);
        inside(&a, size);
        let mine = |x| matches!(x, Action::Inspect(Side::Row(_)));
        let rows = spread(&a, mine);
        assert!(rows.len() >= 9, "{} rows", rows.len());
        let first = rows[0];
        // The wheel shows what lies further down.
        let n = a.inspector.rows.len();
        for _ in 0..n {
            a.shell_wheel(first.x + 20., first.y + 5., 0., -1.);
        }
        look(&mut a, size);
        let last = Action::Inspect(Side::Row(n - 1));
        assert!(a.hits.iter().any(|h| h.action == last));
        // As wide as it goes, nothing else is covered.
        a.layout.set_side(500.);
        look(&mut a, size);
        inside(&a, size);
        let edge = find(&a, Action::Inspect(Side::Edge));
        let field = find(&a, Action::Arrange(Lane::Field));
        assert!(field.x > edge.x && field.w > 500.);
        let buttons = |x| {
            matches!(
                x,
                Snap | Split | Duplicate | Delete | Previous | Next | ZoomIn | ZoomOut | Fit
            )
        };
        assert!(spread(&a, buttons).len() >= 6);
        for tab in [Tab::Tools(10), Tab::Mixer, Tab::Notes, Tab::Devices] {
            a.action(Action::Tab(tab))?;
            look(&mut a, size);
            inside(&a, size);
        }
    }
    Ok(())
}

#[test]
fn the_mixer_fits_the_panel_and_the_window() -> Result<()> {
    for size in ALL {
        for whole in [false, true] {
            let mut a = stage()?;
            a.now.session.tracks[1].lane.mute = true;
            if whole {
                a.layout_show(Kind::Mix)?;
            } else {
                a.action(Action::Tab(Tab::Mixer))?;
            }
            a.pick_folder(1);
            look(&mut a, size);
            let b = look(&mut a, size);
            inside(&a, size);
            // Everything on a strip can be reached.
            let controls = |x| match x {
                Strip(p) => !matches!(p, Desk::Select(_) | Desk::Master),
                _ => false,
            };
            let all = spread(&a, controls);
            let count = |f: fn(&Desk) -> bool| {
                let on = |h: &&Hit| matches!(&h.action, Strip(p) if f(p));
                all.iter().filter(on).count()
            };
            let strips = a.mixer.strips.len();
            let drawn = a
                .hits
                .iter()
                .filter(|h| matches!(h.action, Strip(Desk::Select(_))));
            assert_eq!(drawn.count(), strips.min(a.mixer.shown));
            assert_eq!(count(|p| matches!(p, Desk::Loud)), 1);
            assert!(count(|p| matches!(p, Desk::Volume(_))) >= 2);
            if whole {
                assert!(count(|p| matches!(p, Desk::Insert(..))) >= 9);
                assert!(count(|p| matches!(p, Desk::AddSend(_))) >= 5);
                assert!(!a.hits.iter().any(|h| matches!(h.action, Clip(..) | Resize)));
            }
            // A muted strip has a red key, others do not.
            let keys: Vec<Hit> = a
                .hits
                .iter()
                .filter(|h| matches!(h.action, Mute(_)))
                .copied()
                .collect();
            let red = |h: &Hit| {
                let c = at(&b, h.x + 4., h.y + h.h / 2.);
                c.r() > 180 && c.g() < 110
            };
            for h in keys.iter().filter(|h| h.h > 20.5) {
                assert_eq!(red(h), h.action == Mute(1), "{h:?}");
            }
            // The strip with the focus has a light rim.
            let n = a.mixer.at as u16;
            let h = find(&a, Strip(Desk::Select(n)));
            let rim = at(&b, h.x + h.w / 2., h.y + h.h - 1.);
            assert!(rim.r() > 170, "{rim:?}");
        }
    }
    Ok(())
}

#[test]
fn prompts_and_questions_cover_the_rest() -> Result<()> {
    for size in ALL {
        let mut a = stage()?;
        let plain = look(&mut a, size);
        a.flag_rename()?;
        let asked = look(&mut a, size);
        inside(&a, size);
        assert!(at(&asked, 4., 400.) != at(&plain, 4., 400.));
        let ok = find(&a, Overlay(crate::bridge::Spot::Choice(0)));
        a.type_text("Here")?;
        a.press(ok.x + 5., ok.y + 5.)?;
        assert!(a.now.session.cues.iter().any(|f| f.name == "Here"));
        a.tab_close(0)?;
        look(&mut a, size);
        inside(&a, size);
        let choices = spread(&a, |x| matches!(x, Overlay(crate::bridge::Spot::Choice(_))));
        assert_eq!(choices.len(), 3);
        a.press(choices[2].x + 5., choices[2].y + 5.)?;
        assert_eq!(a.tab_count(), 3);
        // Clicks outside a question do not answer it.
        a.tab_close(0)?;
        look(&mut a, size);
        a.press(3., 300.)?;
        assert!(a.desk.ask.is_some());
        key(&mut a, "Esc")?;
        for id in [
            "edit.history",
            "track.find",
            "project.recent",
            "marker.list",
        ] {
            a.perform(commands::index(id))?;
            look(&mut a, size);
            inside(&a, size);
            key(&mut a, "Esc")?;
        }
    }
    Ok(())
}

#[test]
fn every_layout_and_panel_works_at_every_size() -> Result<()> {
    for size in ALL {
        let mut a = stage()?;
        for kind in [Kind::Arrange, Kind::Edit, Kind::Mix] {
            a.layout_show(kind)?;
            for side in [true, false] {
                if a.layout.side_open() != side {
                    a.layout_side()?;
                }
                for tab in (0..12)
                    .map(Tab::Tools)
                    .chain([Tab::Devices, Tab::Mixer, Tab::Notes])
                {
                    if kind == Kind::Mix {
                        break;
                    }
                    a.action(Action::Tab(tab))?;
                    look(&mut a, size);
                    inside(&a, size);
                    // The divider lies between both and never over them.
                    let bar = find(&a, Resize);
                    let field = find(&a, Action::Arrange(Lane::Field));
                    assert!(field.y + field.h <= bar.y + 4. && field.h > 60.);
                }
                look(&mut a, size);
                inside(&a, size);
            }
        }
    }
    Ok(())
}

/// The inspector and the mixer list the newer devices and the patch, switch
/// them, and open the page of each, whichever layout is on show.
#[test]
fn newer_devices_and_patches_are_listed_switched_and_opened() -> Result<()> {
    use crate::audio::automation::{Owner, Param};
    use crate::audio::{
        modular,
        sound::{self, Kind as Sound},
    };
    use inspector::Field;
    let kinds = [Sound::EqPlus, Sound::Split, Sound::DelayPlus];
    for kind in [Kind::Arrange, Kind::Edit, Kind::Mix] {
        for size in ALL {
            let mut a = stage()?;
            let t = 2;
            let mut rack = sound::Patch {
                enabled: true,
                ..Default::default()
            };
            for kind in kinds {
                rack.insert(None, sound::Module::new(kind))?;
            }
            rack.nest(1, 0, sound::Module::new(Sound::Saturator))?;
            let l = &mut a.now.session.tracks[t].lane;
            assert!(l.folder != 0, "it lies in a folder");
            l.modular = modular::Patch::preset(3);
            l.sound = rack;
            let bus = a.now.session.routing.buses[0].id;
            let effects = &mut a.now.session.routing.buses[0].effects;
            effects.enabled = true;
            effects.insert(None, sound::Module::new(Sound::ReverbPlus))?;
            a.show_track(t)?;
            a.arrange.on = arrange::On::Tracks;
            a.layout_show(kind)?;
            look(&mut a, size);
            inside(&a, size);
            // Every device has a row, those inside splits as well.
            let l = &a.now.session.tracks[t].lane;
            let ids: Vec<u16> = (0..4).map(|i| l.sound.module(i).unwrap().id).collect();
            let place = |a: &Studio, f: Field| {
                let found = a.inspector.rows.iter().position(|r| r.field == f);
                found.unwrap_or_else(|| panic!("no row for {f:?}"))
            };
            for (k, &id) in ids.iter().enumerate() {
                a.inspector.at = place(&a, Field::Module(id));
                a.inspector.focus = true;
                a.inspect_adjust(1, false)?;
                assert!(!a.now.session.tracks[t].lane.sound.module(k).unwrap().on);
                a.action(Undo)?;
                look(&mut a, size);
                a.inspector.at = place(&a, Field::Module(id));
                a.inspector.focus = true;
                a.perform(commands::index("inspector.open"))?;
                look(&mut a, size);
                inside(&a, size);
                assert!(a.device_open(), "{kind:?} {k}");
                assert_eq!(a.viewer.shown[0].module.id, id);
                assert!(a
                    .hits
                    .iter()
                    .any(|h| h.action == Device(device::Part::Plot)));
                a.layout_show(kind)?;
                a.show_track(t)?;
                a.arrange.on = arrange::On::Tracks;
                look(&mut a, size);
            }
            a.inspector.at = place(&a, Field::Patch);
            a.inspector.focus = true;
            a.inspect_adjust(1, false)?;
            assert!(!a.now.session.tracks[t].lane.modular.enabled);
            a.action(Undo)?;
            look(&mut a, size);
            a.inspector.at = place(&a, Field::Patch);
            a.inspector.focus = true;
            a.inspect_open()?;
            look(&mut a, size);
            inside(&a, size);
            let canvas = Action::Patch(patch::Part::Canvas);
            assert!(a.patch_ready() && a.hits.iter().any(|h| h.action == canvas));

            // The same from the mixer, for the track and for the folder's bus.
            a.layout_show(kind)?;
            a.action(Action::Tab(Tab::Mixer))?;
            look(&mut a, size);
            let n = |a: &Studio, lane: fn(&mixer::Lane, u16) -> bool, id: u16| {
                let mut all = a.mixer.strips.iter();
                all.position(|s| lane(&s.lane, id)).unwrap()
            };
            let mine = |l: &mixer::Lane, id: u16| *l == mixer::Lane::Track(id as usize);
            let its = |l: &mixer::Lane, id: u16| matches!(l, mixer::Lane::Folder(_, b) if *b == id);
            let at = n(&a, mine, t as u16);
            let inserts = &a.mixer.strips[at].inserts;
            let named = |outer: bool| -> Vec<&str> {
                let some = inserts.iter().filter(|i| (i.depth == 0) == outer);
                some.map(|i| i.name.as_str()).collect()
            };
            let want = ["Patch", kinds[0].name(), kinds[1].name(), kinds[2].name()];
            assert_eq!(named(true)[..4], want);
            // What is inside of the split stands between, a step to the right.
            assert_eq!(named(false), ["Chain 1", Sound::Saturator.name()]);
            let delay = inserts.iter().position(|i| i.name == want[3]).unwrap();
            assert_eq!(delay, 5);
            a.mixer_select(at)?;
            a.mixer.spot = mixer::Spot::Insert(0);
            a.mixer_do(mixer::Key::Bypass)?;
            assert!(!a.now.session.tracks[t].lane.modular.enabled);
            a.action(Undo)?;
            a.mixer.spot = mixer::Spot::Insert(delay);
            a.mixer_do(mixer::Key::Open)?;
            look(&mut a, size);
            assert!(a.device_open());
            assert_eq!(a.viewer.shown[0].module.kind, Sound::DelayPlus);
            a.action(Action::Tab(Tab::Mixer))?;
            look(&mut a, size);
            a.mixer_select(at)?;
            a.mixer.spot = mixer::Spot::Insert(0);
            a.mixer_do(mixer::Key::Open)?;
            assert!(a.patch_ready());
            a.action(Action::Tab(Tab::Mixer))?;
            look(&mut a, size);
            // The strip with the keys lends its parameter to learning.
            let at = n(&a, mine, t as u16);
            a.mixer_select(at)?;
            a.mixer.spot = mixer::Spot::Pan;
            assert!(a.mixer_ready());
            let learned = a.focused_parameter();
            assert_eq!(learned, Some((Owner::Track(t), Param::Balance)));
            let at = n(&a, its, bus);
            a.mixer_select(at)?;
            a.mixer.spot = mixer::Spot::Volume;
            assert_eq!(
                a.focused_parameter(),
                Some((Owner::Bus(bus), Param::Volume))
            );
            a.mixer.spot = mixer::Spot::Insert(0);
            a.mixer_do(mixer::Key::Open)?;
            look(&mut a, size);
            inside(&a, size);
            assert_eq!(a.viewer.shown[0].module.kind, Sound::ReverbPlus);
        }
    }
    Ok(())
}

#[test]
fn newer_pages_fit_every_layout_with_and_without_the_inspector() -> Result<()> {
    use crate::audio::{
        modular,
        sound::{self, Kind as Sound},
    };
    for size in ALL {
        let mut a = stage()?;
        let t = 2;
        let l = &mut a.now.session.tracks[t].lane;
        l.modular = modular::Patch::preset(0);
        l.sound.enabled = true;
        l.sound.insert(None, sound::Module::new(Sound::EqPlus))?;
        a.show_track(t)?;
        for kind in [Kind::Arrange, Kind::Edit] {
            a.layout_show(kind)?;
            for side in [true, false] {
                if a.layout.side_open() != side {
                    a.layout_side()?;
                }
                for page in control::pages::KINDS {
                    a.open_control(page)?;
                    look(&mut a, size);
                    inside(&a, size);
                    assert!(a.hits.iter().any(|h| matches!(h.action, Tool(_))));
                }
                a.open_device(0)?;
                // They stay when the panel gets tall or the layout comes back.
                a.layout_show(kind)?;
                look(&mut a, size);
                inside(&a, size);
                find(&a, Device(device::Part::Plot));
                a.action(Action::Tab(Tab::Tools(11)))?;
                a.patch.full = false;
                for full in [false, true] {
                    if full {
                        a.patch_key(patch::Key::Full, false)?;
                    }
                    look(&mut a, size);
                    look(&mut a, size);
                    inside(&a, size);
                    find(&a, Action::Patch(patch::Part::Canvas));
                    // Whole or not, the row of projects stays.
                    let tab = find(&a, Action::Project(Row::Tab(0)));
                    assert!(tab.y + tab.h <= crate::workspace::TOP);
                }
                a.patch_key(patch::Key::Full, false)?;
                a.action(Action::Tab(Tab::Notes))?;
                look(&mut a, size);
                inside(&a, size);
                a.action(Action::Tab(Tab::Devices))?;
                look(&mut a, size);
                inside(&a, size);
            }
        }
        // In the mixer's own layout none of them has the keys.
        a.action(Action::Tab(Tab::Tools(11)))?;
        a.patch_key(patch::Key::Load, false)?;
        a.layout_show(Kind::Mix)?;
        look(&mut a, size);
        inside(&a, size);
        assert!(!a.patch_ready() && !a.typing() && a.mixer_ready());
    }
    Ok(())
}
/// Every clip looks like what it holds, whatever else is on its track, and
/// one that is switched off does not hide the one that plays in its place.
#[test]
fn notes_and_audio_on_one_track_are_drawn_as_what_they_are() -> Result<()> {
    let size = (1440, 900);
    let mut a = Studio::new(None)?;
    // Bar 6 is free on the track with notes.
    let mut all = a.now.session.tracks[1].lane.clips.iter();
    let from = all.position(|c| c.start == 4 * 96_000);
    let from = from.context("nothing to move")?;
    a.carry_clips(&[(1, from)], 96_000, |_| Some(0), None)?;
    let t = &a.now.session.tracks[0];
    let find = |keys: bool| {
        let mut all = t.lane.clips.iter().enumerate();
        all.find(|(_, c)| t.keys(c) == keys).map(|(k, _)| k)
    };
    let (audio, notes) = (find(false), find(true));
    let (audio, notes) = (audio.context("no audio")?, notes.context("no notes")?);
    let end = a.now.session.end();
    (a.start, a.span) = (0, end);
    let b = look(&mut a, size);
    let hit = |a: &Studio, k: usize| {
        let mut all = a.hits.iter().filter(|h| h.action == Action::Clip(0, k));
        all.next().copied().context("not in the picture")
    };
    // The line in the middle of a wave is there from end to end. Behind notes
    // it is faint.
    let bright = |h: Hit| {
        let y = h.y + 19. + (h.h - 22.) / 2.;
        let row = (h.x as i32 + 12..(h.x + h.w) as i32 - 12).map(|x| at(&b, x as f32, y));
        let mut all: Vec<u32> = row
            .map(|c| c.r() as u32 + c.g() as u32 + c.b() as u32)
            .collect();
        all.sort_unstable();
        all[all.len() / 2]
    };
    let (one, two) = (bright(hit(&a, audio)?), bright(hit(&a, notes)?));
    assert!(one > two * 3 / 2, "audio {one}, notes {two}");

    let old = a.now.session.tracks[0].lane.clips[audio].clone();
    let off = session::Clip { off: true, ..old };
    a.now.session.tracks[0].lane.clips.push(off);
    let last = a.now.session.tracks[0].lane.clips.len() - 1;
    let top = |a: &mut Studio| -> Result<Action> {
        look(a, size);
        let h = hit(a, audio)?;
        let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
        let over = a.hits.iter().rev().filter(|h| {
            let clip = matches!(h.action, Action::Clip(..));
            clip && x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h
        });
        over.map(|h| h.action).next().context("nothing there")
    };
    (a.now.track, a.now.clip) = (0, audio);
    assert_eq!(top(&mut a)?, Action::Clip(0, audio));
    a.step_clip(1)?;
    assert_eq!(a.now.clip, last);
    assert_eq!(top(&mut a)?, Action::Clip(0, last));
    a.step_clip(-1)?;
    assert_eq!(top(&mut a)?, Action::Clip(0, audio));
    Ok(())
}

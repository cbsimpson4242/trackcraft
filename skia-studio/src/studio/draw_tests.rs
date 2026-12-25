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
            a.now.session.folder_mut(id).unwrap().look.color = 3 * id as u8;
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

// SPDX-License-Identifier: GPL-3.0-or-later
//! The stems view in several windows and in every layout of them.
use super::*;
use session::{folders::Row, stemtypes::Type};

fn typed() -> Result<Studio> {
    let mut a = wide(4)?;
    for (i, of) in [Type::Drums, Type::Drums, Type::Bass].into_iter().enumerate() {
        a.now.session.set_type(Row::Track(i), Some(of));
    }
    Ok(a)
}
/// Strips that stand for a type in window `w`, as they were drawn there.
fn types(a: &mut Studio, w: usize) -> usize {
    a.window_enter(a.window_ids()[w]);
    let m = &a.mixer;
    let own = (0..m.count()).filter(|k| m.group(m.strip_at(*k)).is_some());
    own.count()
}

#[test]
fn each_window_has_its_own_view_of_the_mixer_and_keeps_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = typed()?;
        a.load_settings(Some(file.clone()));
        a.windows_start(TWO.to_vec());
        seen(&mut a);
        Ok(a)
    };
    let mut a = start()?;
    a.windows_use("dual-mixer")?;
    side_by_side(&mut a);
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Devices", "Mixer, Grid"]);
    a.window_enter(a.window_ids()[1]);
    a.window_pane(1, 0);
    run(&mut a, "view.stems")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Devices", "Stems, Grid"]);
    // The other window can have the mixer as its page, as it always was.
    a.window_enter(a.window_ids()[0]);
    a.action(Tab(Tab::Mixer))?;
    a.windows_settle();
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Mixer", "Stems, Grid"]);
    for _ in 0..2 {
        assert_eq!(types(&mut a, 0), 0);
        a.window_pane(1, 0);
        assert_eq!(types(&mut a, 1), 3);
        seen(&mut a);
    }
    a.windows_keep();
    drop(a);

    let mut a = start()?;
    assert_eq!(titles(&a), ["Arrangement, Mixer", "Stems, Grid"]);
    // And the other way around: the page below the arrangement.
    a.window_enter(a.window_ids()[0]);
    run(&mut a, "view.stems")?;
    a.window_enter(a.window_ids()[1]);
    a.window_pane(1, 0);
    run(&mut a, "view.stems")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Stems", "Mixer, Grid"]);
    a.windows_keep();
    drop(a);
    let mut a = start()?;
    assert_eq!(titles(&a), ["Arrangement, Stems", "Mixer, Grid"]);
    assert_eq!(types(&mut a, 0), 3);
    Ok(())
}
/// The page has a name of its own in the file, and an unknown one is left out.
#[test]
fn the_view_is_one_of_the_pages_that_have_a_name() {
    use displays::{page_name, page_of};
    use windows::Inset;
    assert_eq!(page_name(Tab::Mixer, Inset::Stems), "stems");
    assert!(page_of("stems") == Some((Tab::Mixer, Inset::Stems)));
    assert!(page_of("mixer") == Some((Tab::Mixer, Inset::None)));
    assert!(page_of("something later").is_none());
}
#[test]
fn it_is_drawn_and_worked_in_every_layout_of_windows() -> Result<()> {
    for id in PROFILES {
        let mut a = typed()?;
        a.windows_start(TWO.to_vec());
        a.windows_use(id)?;
        seen(&mut a);
        run(&mut a, "view.stems")?;
        for size in [(1440, 900), (1160, 740)] {
            all(&mut a, size);
            let w = a.windows.focus;
            let hits = a.window_hits(w);
            let part = |f: &dyn Fn(&mixer::Part) -> bool| {
                let own = |h: &&crate::bridge::Hit| matches!(&h.action, Action::Strip(p) if f(p));
                hits.iter().filter(own).count()
            };
            let faders = part(&|p| matches!(p, mixer::Part::Volume(_)));
            assert!(faders >= 2, "{id} {size:?} {faders} {w} {:?}", titles(&a));
            // One for each mixer that is seen, and there can be another one.
            let panes = a.windows.list[w].panes.len();
            let buttons = part(&|p| *p == mixer::Part::Stems);
            assert!((1..=panes).contains(&buttons), "{id} {size:?} {buttons}");
        }
        let w = a.windows.focus;
        assert!(types(&mut a, w) == 3, "{id}");
        // A trim goes down by the keys, and the members stay.
        let n = a.mixer.strip_at(0);
        a.mixer_select(n)?;
        let w = a.windows.focus;
        press(&mut a, w, "Down")?;
        let trims = &a.now.session.routing.master.trims;
        assert!(trims.gain(&Type::Drums) < 1., "{id}: {}", a.status);
        assert_eq!(a.now.session.tracks[0].lane.volume, wide(1)?.now.session.tracks[0].lane.volume);
        // The view belongs to the window that shows it, and to no other.
        for other in 0..a.windows.list.len() {
            let own = usize::from(other == w) * 3;
            assert_eq!(types(&mut a, other), own, "{id} {other}");
        }
        a.window_enter(a.window_ids()[w]);
        // The button on the master strip leads back.
        tap(&mut a, w, Action::Strip(mixer::Part::Stems))?;
        assert_eq!(types(&mut a, w), 0, "{id}");
    }
    Ok(())
}

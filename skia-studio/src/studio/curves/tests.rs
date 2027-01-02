// SPDX-License-Identifier: GPL-3.0-or-later
//! The curve window as a person uses it, for every place that draws a curve.
use super::{super::shell_tests::*, *};
use crate::audio::{
    curves::{built_in, Dot, MOST},
    modular::{self, Kind as Node},
    modulation::Kind as Mover,
    sound::contour,
};
use browser::tests::{begin, settle};

#[path = "tests/joint.rs"]
mod joint;
#[path = "tests/parts.rs"]
mod parts;
#[path = "tests/tools.rs"]
mod tools_there;

/// Modules and modulators that draw one.
const NODES: [Node; 7] = [
    Node::DrawnWave,
    Node::DrawnPhase,
    Node::DrawnLfo,
    Node::DrawnEnv,
    Node::DrawnShape,
    Node::Steps,
    Node::Array,
];
const MOVERS: [Mover; 5] = [
    Mover::Drawn,
    Mover::Reshape,
    Mover::Path,
    Mover::Steps,
    Mover::Stack,
];

fn open(dir: &Path) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks.truncate(1);
    begin(&mut a, dir);
    Ok(a)
}
fn with_node(a: &mut Studio, kind: Node) -> Result<()> {
    let mut p = modular::Patch::default();
    let at = p.add(modular::Node::new(kind))?;
    let id = p.nodes[at].id;
    a.now.session.tracks[0].lane.modular = p;
    a.action(Tab(Tab::Tools(11)))?;
    see(a);
    a.patch.focus = Some(id);
    see(a);
    Ok(())
}
fn with_mover(a: &mut Studio, kind: Mover) -> Result<()> {
    a.action(Tab(Tab::Tools(PAGE)))?;
    a.sway_new(kind)?;
    if kind == Mover::Stack {
        // Its voices lie along a curve only if it is told so.
        let all = &mut a.now.session.tracks[0].lane.modulation.list;
        let m = all.last_mut().context("no modulator")?;
        audio::modulation::spreads::choose(&mut m.params, audio::modulation::spreads::CURVE);
    }
    a.action(Tab(Tab::Tools(PAGE)))?;
    see(a);
    Ok(())
}
const PAGE: usize = super::modulation::PAGE;
fn with_device(a: &mut Studio) -> Result<()> {
    let mut m = Module::new(Sort::Contour);
    m.id = 1;
    let sound = &mut a.now.session.tracks[0].lane.sound;
    sound.enabled = true;
    sound.insert(None, m)?;
    a.action(Tab(Tab::Tools(6)))?;
    see(a);
    a.perform(commands::index("go.device"))?;
    see(a);
    Ok(())
}
/// One project for each place that draws a curve, with the window open.
fn places_of(dir: &Path) -> Result<Vec<(String, Studio)>> {
    let mut out = vec![];
    for kind in NODES {
        let mut a = open(dir)?;
        with_node(&mut a, kind)?;
        out.push((format!("{kind:?}"), a));
    }
    for kind in MOVERS {
        let mut a = open(dir)?;
        with_mover(&mut a, kind)?;
        out.push((format!("{kind:?}"), a));
    }
    let mut a = open(dir)?;
    with_device(&mut a)?;
    out.push(("Contour".into(), a));
    for (name, a) in &mut out {
        a.perform(commands::index("shape.edit"))
            .with_context(|| name.clone())?;
        assert!(a.drawing(), "{name}");
        assert_eq!(a.layers()[0], commands::Context::Board, "{name}");
    }
    Ok(out)
}
/// The project can be saved and opened, and is the same again.
fn sound(a: &Studio, dir: &Path) -> Result<()> {
    let path = dir.join("Kept.tcs");
    a.now.session.save(&path, true)?;
    let again = Session::open(&path)?;
    ensure!(lane(&again) == lane(&a.now.session), "It is read otherwise");
    Ok(())
}
fn lane(s: &Session) -> String {
    let l = &s.tracks[0].lane;
    let all = (&l.modular, &l.modulation, &l.sound.modules);
    serde_json::to_string(&all).unwrap()
}
fn kept(a: &Studio) -> String {
    lane(&a.now.session)
}
fn drawing(a: &Studio) -> Drawing {
    a.curves_shown().expect("a curve").0
}
fn at(a: &Studio) -> usize {
    a.desk.board.as_ref().unwrap().at
}
/// The middle of a point on the canvas.
fn spot(a: &Studio, k: usize) -> (f32, f32) {
    let d = drawing(a);
    let f = Frame::of(find(a, Action::Curves(Part::Canvas)), d.low());
    f.spot(d.points[k].at, d.points[k].level)
}
fn place(a: &Studio, x: f64, y: f64) -> (f32, f32) {
    let f = Frame::of(find(a, Action::Curves(Part::Canvas)), drawing(a).low());
    f.spot(x, y)
}

#[test]
fn every_curve_is_edited_by_keys_and_an_undo_brings_it_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, mut a) in places_of(dir.path())? {
        let before = kept(&a);
        let (from, first) = (steps(&a), drawing(&a));
        let limits = a.curves_shown().unwrap().1;
        // Level by a grid of quarters: exact places, from anywhere.
        a.curves_key(Key::Edge(false))?;
        while a.desk.board.as_ref().unwrap().grid.up != 4 {
            a.curves_key(Key::Level(1))?;
        }
        for _ in 0..5 {
            key(&mut a, "Down")?;
        }
        key(&mut a, "Up")?;
        let d = drawing(&a);
        let quarter = d.low() + (1. - d.low()) / 4.;
        assert!((d.points[0].level - quarter).abs() < 1e-6, "{name}");
        assert!(steps(&a) > from, "{name}: nothing to undo");
        let count = d.points.len();
        if limits.even && !limits.steps {
            assert_eq!(count, contour::POINTS);
            assert!(key(&mut a, "Enter").is_err() && key(&mut a, "Right").is_err());
        } else {
            for _ in count..limits.most {
                key(&mut a, "Enter")?;
            }
            assert_eq!(drawing(&a).points.len(), limits.most, "{name}");
            assert!(key(&mut a, "Enter").is_err(), "{name} takes more");
            if !limits.steps {
                // A held key fills the whole curve and not one corner of it.
                let d = drawing(&a);
                let gaps = d.points.windows(2).map(|p| p[1].at - p[0].at);
                let widest = gaps.fold(0., f64::max);
                assert!(widest < 4. / limits.most as f64, "{name}: {widest}");
            }
            key(&mut a, "Delete").with_context(|| name.clone())?;
            assert_eq!(drawing(&a).points.len(), limits.most - 1, "{name}");
        }
        sound(&a, dir.path()).with_context(|| name.clone())?;
        for _ in 0..200 {
            if steps(&a) == from {
                break;
            }
            key(&mut a, "Ctrl+Z")?;
        }
        assert!(kept(&a) == before, "{name} came back otherwise");
        assert_eq!(drawing(&a), first, "{name}");
        key(&mut a, "Esc")?;
        assert!(!a.drawing());
    }
    Ok(())
}
#[test]
fn lines_and_bends_are_the_same_everywhere() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, mut a) in places_of(dir.path())? {
        let limits = a.curves_shown().unwrap().1;
        key(&mut a, "Home")?;
        if limits.even {
            assert!(key(&mut a, "B").is_err() && key(&mut a, "Ctrl+Up").is_err());
            continue;
        }
        // Halfway between a low and a high point.
        let edit = Drawing::new(
            false,
            vec![
                Dot::new(0., 0., Line::Straight),
                Dot::new(0.5, 1., Line::Straight),
                Dot::new(1., 0., Line::Straight),
            ],
        );
        let goal = a.desk.board.as_ref().unwrap().goal;
        a.curves_put(goal, "Test", &edit)?;
        let low = drawing(&a).read(0.);
        let half = |a: &Studio| {
            let d = drawing(a);
            (d.read(0.25) - low) / (d.points[1].level - low)
        };
        let mut seen = vec![];
        for _ in 0..4 {
            let line = drawing(&a).points[0].line;
            seen.push((line.choice(), half(&a)));
            key(&mut a, "B")?;
        }
        let line = |k: usize| seen.iter().find(|s| s.0 == k).unwrap().1;
        assert_eq!((line(0), line(1), line(3)), (0., 0.5, 0.5), "{name}");
        assert!(line(2) > 0.6, "{name}: bent early by {}", line(2));
        // Up is early and down is late, whatever formula the place has.
        for _ in 0..12 {
            key(&mut a, "Ctrl+Up")?;
        }
        assert!(half(&a) > 0.9, "{name}");
        for _ in 0..24 {
            key(&mut a, "Ctrl+Down")?;
        }
        assert!(half(&a) < 0.1, "{name}: {}", half(&a));
        sound(&a, dir.path()).with_context(|| name.clone())?;
    }
    Ok(())
}
#[test]
fn points_are_added_dragged_bent_and_removed_with_the_pointer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    with_mover(&mut a, Mover::Drawn)?;
    click(
        &mut a,
        Action::Command(commands::index("shape.edit") as u16),
    )?;
    assert!(a.drawing());
    see(&mut a);
    let start = drawing(&a).points.len();
    let before = steps(&a);
    // A click adds one on the grid, and the drag that follows takes it along.
    let (from, to) = (place(&a, 0.32, 0.41), place(&a, 0.44, 0.8));
    drag(&mut a, from, to)?;
    let d = drawing(&a);
    assert_eq!(d.points.len(), start + 1);
    assert_eq!(steps(&a), before + 1, "one gesture is one step");
    let k = at(&a);
    assert_eq!(d.points[k].at, 7. / 16.);
    assert!((d.points[k].level - 0.8).abs() < 0.01);
    // Shift leaves the grid.
    see(&mut a);
    hold(&mut a, "Shift");
    let from = spot(&a, k);
    drag(&mut a, from, (from.0 + 7., from.1))?;
    hold(&mut a, "");
    let moved = drawing(&a).points[k].at;
    assert!(moved > 7. / 16. && moved < 0.5 && moved * 16. % 1. != 0.);
    // Ctrl bends the line under the pointer and moves no point.
    see(&mut a);
    let places: Vec<_> = drawing(&a).points.iter().map(|p| (p.at, p.level)).collect();
    hold(&mut a, "Ctrl");
    let from = place(&a, moved + 0.02, 0.4);
    drag(&mut a, from, (from.0, from.1 - 60.))?;
    hold(&mut a, "");
    let d = drawing(&a);
    assert!(d.points[k].bend != 0., "{:?}", d.points[k]);
    assert_eq!(
        d.points.iter().map(|p| (p.at, p.level)).collect::<Vec<_>>(),
        places
    );
    // A right click takes it away.
    see(&mut a);
    let (x, y) = spot(&a, k);
    a.secondary(x, y)?;
    assert_eq!(drawing(&a).points.len(), start);
    // Nothing behind the window is reached, wherever one clicks.
    let id = a.now.id;
    for x in (6..1440).step_by(31) {
        for y in (6..860).step_by(37) {
            let hit = a.hit(x as f32, y as f32).map(|h| h.action);
            assert!(matches!(hit, Some(Action::Curves(_))), "{hit:?} at {x} {y}");
        }
    }
    assert_eq!(a.now.id, id);
    Ok(())
}
#[test]
fn steps_and_the_spectral_curve_are_painted() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    with_mover(&mut a, Mover::Steps)?;
    a.curves_open()?;
    see(&mut a);
    let n = drawing(&a).points.len();
    let (from, to) = (place(&a, 0.01, 0.), place(&a, 0.99, 1.));
    let before = steps(&a);
    drag(&mut a, from, to)?;
    let d = drawing(&a);
    assert_eq!((steps(&a), d.points.len()), (before + 1, n));
    assert!(
        d.points.windows(2).all(|w| w[0].level < w[1].level),
        "{d:?}"
    );
    let mut a = open(dir.path())?;
    with_device(&mut a)?;
    a.curves_open()?;
    for side in [0, 1] {
        see(&mut a);
        let (from, to) = (place(&a, 0., 0.2), place(&a, 1., 0.9));
        drag(&mut a, from, to)?;
        let p = &a.now.session.tracks[0].lane.sound.modules[0].params;
        let own = &p[contour::HEAD + side * contour::POINTS..][..contour::POINTS];
        assert!(own.windows(2).all(|w| w[0] < w[1]), "{own:?}");
        key(&mut a, "O")?;
    }
    Ok(())
}
#[test]
fn a_curve_is_kept_under_a_name_and_used_in_another_place() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    with_mover(&mut a, Mover::Drawn)?;
    // One with all kinds of lines and as many points as there can be.
    let dots = (0..MOST).map(|i| Dot {
        at: i as f64 / (MOST - 1) as f64,
        level: ((i * 37) % 64) as f64 / 64.,
        line: [
            Line::Hold,
            Line::Straight,
            Line::Curved,
            Line::Smooth,
            Line::Bent,
        ][i % 5],
        bend: [0., 0., 0.5, 0., -0.25][i % 5],
    });
    let whole = Drawing::new(false, dots.collect());
    let goal = a.curves_here().unwrap();
    a.curves_put(goal, "Test", &whole)?;
    a.curves_open()?;
    let first = drawing(&a);
    key(&mut a, "S")?;
    // The form lies over the window and takes the letters.
    a.type_text("Jagged hills")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(a.drawing(), "the window is still there");
    let folder = dir.path().join("data/trackcraft/library/Drawn curve");
    let file = std::fs::read_dir(&folder)?.next().unwrap()?.path();
    let head = session::preset::peek(&file)?;
    assert_eq!((head.kind, head.facts.picture.len()), (Kind::Shape, 49));
    let data = std::fs::read(&file)?;
    let own = dir.path().to_string_lossy().to_string();
    assert!(!String::from_utf8_lossy(&data).contains(&own));
    // The pictures show it first, and a click on it uses it. In a patch, the
    // lines are bent by the formula that they were drawn with.
    let mut b = open(dir.path())?;
    with_node(&mut b, Node::DrawnPhase)?;
    b.perform(commands::index("shape.choose"))?;
    settle(&mut b)?;
    let list = b.curves_list();
    assert_eq!(list[0].about.name, "Jagged hills");
    assert_eq!(list.len(), built_in::all().len() + 1);
    click(&mut b, Action::Curves(Part::Row(0)))?;
    settle(&mut b)?;
    assert!(b.drawing());
    let there = drawing(&b);
    for i in 0..=5000 {
        let x = i as f64 / 5000.;
        let (p, q) = (first.read(x), there.read(x));
        assert!((p - q).abs() < 1e-6, "{p} and {q} at {x}");
    }
    let n = b.now.session.tracks[0].lane.modular.nodes[0].clone();
    assert_eq!(n.points(), MOST);
    // The list can be narrowed to those that were saved.
    b.curves_key(Key::Category(1))?;
    assert_eq!(b.curves_list().len(), 1);
    // The browser puts it there as well, without the window.
    key(&mut b, "Esc")?;
    b.perform(commands::index("edit.undo"))?;
    b.browser_panel()?;
    settle(&mut b)?;
    browser::tests::search(&mut b, "Jagged hills")?;
    see(&mut b);
    key(&mut b, "Enter")?;
    settle(&mut b)?;
    let again = &b.now.session.tracks[0].lane.modular.nodes[0];
    assert!(*again == n, "{}", b.status);
    Ok(())
}
#[test]
fn every_curve_of_the_program_goes_everywhere_from_the_list() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, mut a) in places_of(dir.path())? {
        settle(&mut a)?;
        key(&mut a, "P")?;
        let count = a.curves_list().len();
        assert_eq!(count, built_in::all().len());
        for k in 0..count {
            let item = a.curves_list()[k].clone();
            assert_eq!(a.desk.board.as_ref().unwrap().pick, k);
            key(&mut a, "Enter")?;
            settle(&mut a)?;
            sound(&a, dir.path()).with_context(|| format!("{} in {name}", item.about.name))?;
            key(&mut a, "Tab")?;
        }
        // The arrows go through both columns.
        key(&mut a, "Home")?;
        keys(&mut a, "Down Right")?;
        assert_eq!(a.desk.board.as_ref().unwrap().pick, 3);
        key(&mut a, "P")?;
        assert!(!a.desk.board.as_ref().unwrap().listing);
    }
    Ok(())
}
#[test]
fn the_window_goes_with_its_curve() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    assert!(a.curves_open().is_err());
    with_mover(&mut a, Mover::Drawn)?;
    a.curves_open()?;
    a.action(Undo)?;
    assert!(!a.drawing(), "its modulator is gone");
    see(&mut a);
    assert!(!a.hits.iter().any(|h| matches!(h.action, Action::Curves(_))));
    a.action(Redo)?;
    assert!(a.drawing());
    // Keys that would change the page behind it do nothing.
    let id = a.now.id;
    for k in ["Ctrl+D", "Ctrl+T", "M", "F4", "Page Down"] {
        key(&mut a, k)?;
    }
    assert!(a.now.id == id && a.tab == Tab::Tools(PAGE) && a.drawing());
    // The help is about the window, and takes its place.
    a.hover = None;
    key(&mut a, "Shift+F1")?;
    assert!(!a.drawing(), "the panel lies below the window");
    let panel = a.desk.help.panel.take().expect("the help");
    assert_eq!(panel.reader.place.topic, "panel.curves");
    a.curves_open()?;
    // Letters play notes while the piano is on, and the arrows still work.
    a.perform(commands::index("keys.piano"))?;
    let lines = drawing(&a);
    let b = Some(sdl2::keyboard::Scancode::B);
    assert!(a.piano_key(b, true, false, false), "the letter is a note");
    a.piano_key(b, false, false, false);
    assert_eq!(drawing(&a), lines);
    key(&mut a, "Up")?;
    assert_ne!(drawing(&a), lines);
    Ok(())
}
/// A frame at another scale of the interface.
fn scaled(a: &mut Studio, (w, h): (u32, u32), by: f32) -> (f32, f32) {
    let size = (w as i32, h as i32);
    let mut surface = skia_safe::surfaces::raster_n32_premul(size).unwrap();
    let (lw, lh) = (w as f32 / by, h as f32 / by);
    a.tick().unwrap();
    a.refresh_tools(lh);
    let mut hits = vec![];
    surface.canvas().scale((by, by));
    crate::workspace::draw(
        &mut crate::paint::Draw {
            canvas: surface.canvas(),
            fonts: &fonts(),
            hits: &mut hits,
            sx: by,
            sy: by,
        },
        &a.view(),
        lw,
        lh,
    );
    a.hits = hits;
    (lw, lh)
}
#[test]
fn the_window_fits_every_size_theme_and_scale() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut all = places_of(dir.path())?;
    for (name, a) in &mut all {
        settle(a)?;
        for theme in crate::theme::Theme::ALL {
            a.dress(theme, 0);
            for (size, by) in [
                ((1440, 900), 1.),
                ((1160, 740), 1.),
                ((1440, 900), 1.25),
                ((1920, 1080), 1.5),
                ((1160, 740), 0.8),
            ] {
                let (w, h) = scaled(a, size, by);
                let own: Vec<Hit> = a
                    .hits
                    .iter()
                    .filter(|h| matches!(h.action, Action::Curves(_)))
                    .copied()
                    .collect();
                let panel = find(a, Action::Curves(Part::Panel));
                let what = format!("{name} {size:?} {by}");
                assert!(panel.x >= 0. && panel.y >= 0., "{what}");
                assert!(panel.x + panel.w <= w && panel.y + panel.h <= h, "{what}");
                let inner = own
                    .iter()
                    .filter(|h| !matches!(h.action, Action::Curves(Part::Back | Part::Panel)));
                let inner: Vec<&Hit> = inner.collect();
                assert!(inner.len() > 10, "{what}");
                for (i, p) in inner.iter().enumerate() {
                    assert!(
                        p.x >= panel.x
                            && p.y >= panel.y
                            && p.x + p.w <= panel.x + panel.w + 0.1
                            && p.y + p.h <= panel.y + panel.h + 0.1,
                        "{what}: {p:?} leaves the window"
                    );
                    for q in &inner[i + 1..] {
                        let apart = p.x + p.w <= q.x + 0.1
                            || q.x + q.w <= p.x + 0.1
                            || p.y + p.h <= q.y + 0.1
                            || q.y + q.h <= p.y + 0.1;
                        assert!(apart, "{what}: {p:?} covers {q:?}");
                    }
                }
            }
        }
    }
    Ok(())
}
